//! Generated picture references can travel with a Chat; their bytes are local.
use super::*;
use crate::appearance::theme::Color;
use crate::controls::{Button, ControlFeedback};
use crate::views::caption;
use amplefile_desktop::ui::{icons, tokens};
use amplefile_engine::{ChatToolImage, generated_image_path, read_generated_image};
use amplefile_host::HostClient;
use gpui::{AnyElement, App, Div, Image, ObjectFit, SharedString, Stateful, Window, div};
use gpui_component::{Disableable, Sizable};
use std::{
    collections::{HashSet, VecDeque},
    io,
    sync::Arc,
};

struct Cached {
    id: String,
    preview: Option<Arc<Image>>,
    placed: bool,
}

#[derive(IntoElement)]
struct PictureFrame {
    id: SharedString,
    picture: AnyElement,
    toolbar: Stateful<Div>,
    copied: bool,
}

impl RenderOnce for PictureFrame {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = w
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let toolbar = self
            .toolbar
            .opacity(f32::from(self.copied || focus.contains_focused(w, cx)));
        div()
            .id(self.id.clone())
            .relative()
            .group(self.id)
            .track_focus(&focus)
            .child(self.picture)
            .child(toolbar)
    }
}

#[derive(Default)]
pub struct Pictures {
    ready: VecDeque<Cached>,
    pending: HashSet<String>,
    working: HashSet<String>,
    copied: Option<(String, gpui::Task<()>)>,
}

impl Pictures {
    pub fn ready(&self, id: &str) -> bool {
        self.ready.iter().any(|v| v.id == id && v.preview.is_some())
    }
}

pub fn portable(message: &amplefile_core::ChatMessage) -> impl Iterator<Item = &serde_json::Value> {
    message
        .details
        .get("workTrail")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|step| step.get("image"))
}

impl FileManager {
    fn copy_chat_picture(&mut self, id: String, w: &Window, cx: &mut Context<Self>) {
        crate::file_clipboard::install(w, cx);
        let state = self.state.clone();
        let generation = self.chat.generation;
        let picture_id = id.clone();
        let read = cx.background_executor().spawn(async move {
            let (picture, bytes) = read_generated_image(&state, &picture_id)?;
            if picture.mime_type == "image/png" {
                return Ok(bytes);
            }
            let image = image::load_from_memory(&bytes).map_err(io::Error::other)?;
            let mut png = io::Cursor::new(Vec::new());
            image
                .write_to(&mut png, image::ImageFormat::Png)
                .map_err(io::Error::other)?;
            Ok::<_, io::Error>(png.into_inner())
        });
        cx.spawn(async move |view, cx| {
            let result = read.await;
            let _ = view.update(cx, |v, cx| {
                if v.chat.generation == generation {
                    match result.and_then(|bytes| crate::file_clipboard::write_png(bytes, cx)) {
                        Ok(()) => {
                            let clear = cx.spawn(async move |view, cx| {
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(1600))
                                    .await;
                                let _ = view.update(cx, |v, cx| {
                                    v.chat.pictures.copied = None;
                                    cx.notify();
                                });
                            });
                            v.chat.pictures.copied = Some((id, clear));
                            cx.notify();
                        }
                        Err(error) => {
                            v.chat.error = Some(format!("Couldn’t copy the picture. {error}"));
                            cx.notify();
                        }
                    }
                }
            });
        })
        .detach();
    }

    fn load_chat_picture(&mut self, id: String, generation: u64, cx: &mut Context<Self>) {
        let slots = &mut self.chat.pictures;
        if self.chat.generation != generation
            || slots.pending.len() >= 2
            || slots.ready.iter().any(|v| v.id == id)
            || !slots.pending.insert(id.clone())
        {
            return;
        }
        let state = self.state.clone();
        let lookup = id.clone();
        let scope = self
            .folder
            .as_ref()
            .filter(|_| !self.agent)
            .map(|folder| folder.id.clone());
        let load = cx.background_executor().spawn(async move {
            let (_, bytes) = read_generated_image(&state, &lookup)?;
            let preview = crate::preview::raster_thumbnail(bytes, 480)?;
            let placed = scope.is_some_and(|folder| {
                HostClient::launch(&state)
                    .and_then(|host| host.generated_image_placement(&folder, &lookup))
                    .is_ok_and(|p| p.is_some())
            });
            Ok::<_, io::Error>((preview, placed))
        });
        cx.spawn(async move |view, cx| {
            let result = load.await;
            let _ = view.update(cx, |v, cx| {
                if v.chat.generation != generation {
                    return;
                }
                let slots = &mut v.chat.pictures;
                slots.pending.remove(&id);
                let (preview, placed) = result
                    .map(|(image, placed)| (Some(image), placed))
                    .unwrap_or_default();
                slots.ready.push_back(Cached {
                    id,
                    preview,
                    placed,
                });
                while slots.ready.len() > 32 {
                    slots.ready.pop_front();
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn folder_picture(
        &mut self,
        id: String,
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.folder.as_ref().filter(|_| !self.agent) else {
            return;
        };
        if !self.chat.pictures.ready(&id) || !self.chat.pictures.working.insert(id.clone()) {
            return;
        }
        let scope = folder.id.clone();
        let root = folder.root.clone();
        let state = self.state.clone();
        let generation = self.chat.generation;
        let lookup = id.clone();
        let effect = cx.background_executor().spawn(async move {
            let host = HostClient::launch(&state)?;
            if reveal {
                return host.generated_image_placement(&scope, &lookup);
            }
            let result = host.add_generated_image(&scope, &lookup)?;
            result["result"]["path"]
                .as_str()
                .map(|s| Some(s.to_owned()))
                .ok_or_else(|| io::Error::other("No saved picture was returned"))
        });
        cx.spawn_in(w, async move |view, w| {
            let result = effect.await;
            let _ = view.update_in(w, |v, w, cx| {
                if v.chat.generation != generation {
                    return;
                }
                v.chat.pictures.working.remove(&id);
                match result {
                    Ok(relative) => {
                        if let Some(picture) = v.chat.pictures.ready.iter_mut().find(|p| p.id == id)
                        {
                            picture.placed = relative.is_some();
                        }
                        if reveal && let Some(relative) = relative {
                            let file = root.join(relative);
                            if let Some(parent) = file.parent() {
                                if v.path == parent
                                    && let Some(index) =
                                        v.entries.iter().position(|e| e.path == file)
                                {
                                    v.select(index, false, false, w, cx);
                                } else {
                                    v.reveal_on_load = Some(file.clone());
                                    if v.path == parent {
                                        v.load(w, cx);
                                    } else {
                                        v.go(parent.to_path_buf(), w, cx);
                                    }
                                }
                            }
                        } else if reveal {
                            v.chat.error = Some("This picture is no longer in the folder.".into());
                        }
                    }
                    Err(e) => v.chat.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn open_chat_picture(&mut self, id: String, cx: &mut Context<Self>) {
        let state = self.state.clone();
        let check = cx
            .background_executor()
            .spawn(async move { generated_image_path(&state, &id) });
        cx.spawn(async move |view, cx| {
            let path = check.await;
            let _ = view.update(cx, |v, cx| match path {
                Ok(path) => cx.open_with_system(&path),
                Err(e) => {
                    v.chat.error = Some(e.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn chat_picture(
        &self,
        row: &str,
        picture: ChatToolImage,
        cx: &Context<Self>,
    ) -> AnyElement {
        let key = picture.id;
        let state = &self.chat.pictures;
        let label = picture.name;
        let mut card = div().flex().flex_col().gap(px(4.)).w_full();
        match state.ready.iter().find(|v| v.id == key) {
            Some(Cached {
                preview: Some(image),
                placed,
                ..
            }) => {
                let open = key.clone();
                let frame_id = SharedString::from(format!("picture-frame-{row}-{key}"));
                let id = SharedString::from(format!("chat-picture-{row}-{key}"));
                let picture = crate::semantics::Description::new(
                    id.clone(),
                    accesskit::Role::Button,
                    format!("Open {label}"),
                )
                .press(
                    div()
                        .id(id)
                        .w_full()
                        .h(px(154.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .cursor_default()
                        .hover(|s| s.border_color(crate::appearance::rgb(Color::AccentText)))
                        .child(
                            gpui::img(image.clone())
                                .size_full()
                                .object_fit(ObjectFit::Contain),
                        ),
                    cx.listener(move |v, _, _, cx| v.open_chat_picture(open.clone(), cx)),
                );
                let copy = key.clone();
                let copied = state.copied.as_ref().is_some_and(|(id, _)| id == &key);
                let mut actions = crate::views::row()
                    .id(SharedString::from(format!("picture-actions-{row}-{key}")))
                    .absolute()
                    .bottom(px(8.))
                    .right(px(8.))
                    .gap(px(6.))
                    .group_hover(frame_id.clone(), |style| style.opacity(1.))
                    .transition_feedback_with(120, None, crate::motion::ease)
                    .child(
                        Button::new(SharedString::from(format!("copy-picture-{row}-{key}")))
                            .label(if copied { "Copied" } else { "Copy" })
                            .tooltip(if copied { "Copied" } else { "Copy Picture" })
                            .small()
                            .accessible_as(
                                accesskit::Role::Button,
                                if copied { "Copied" } else { "Copy Picture" },
                            )
                            .h(px(28.))
                            .px(px(10.))
                            .children(copied.then(|| icons::glyph("check", tokens::SPACE_12)))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                v.copy_chat_picture(copy.clone(), w, cx)
                            })),
                    );
                if self.folder.is_some() && !self.agent {
                    let reveal = *placed;
                    let busy = state.working.contains(&key);
                    let action = if reveal {
                        "Show in Files"
                    } else {
                        "Add to Folder"
                    };
                    actions = actions.child(
                        Button::new(SharedString::from(format!("place-picture-{row}-{key}")))
                            .label(action)
                            .accessible_as(accesskit::Role::Button, format!("{action}, {label}"))
                            .small()
                            .h(px(28.))
                            .px(px(10.))
                            .disabled(busy)
                            .on_click(cx.listener(move |v, _, w, cx| {
                                v.folder_picture(key.clone(), reveal, w, cx)
                            })),
                    );
                }
                return card
                    .child(PictureFrame {
                        id: frame_id,
                        picture: picture.into_any_element(),
                        toolbar: actions,
                        copied,
                    })
                    .child(caption(label))
                    .into_any_element();
            }
            Some(_) => {
                let text = format!("Couldn’t load {label}.");
                return card
                    .child(crate::semantics::text(
                        SharedString::from(format!("missing-picture-{row}-{key}")),
                        text.clone(),
                        caption(text),
                    ))
                    .child(
                        Button::new(SharedString::from(format!("retry-picture-{row}-{key}")))
                            .label("Try Again")
                            .compact()
                            .accessible()
                            .on_click(cx.listener(move |v, _, _, cx| {
                                if v.chat.pictures.pending.len() < 2 {
                                    v.chat.pictures.ready.retain(|cached| cached.id != key);
                                    v.load_chat_picture(key.clone(), v.chat.generation, cx);
                                    cx.notify();
                                }
                            })),
                    )
                    .into_any_element();
            }
            None => {
                let view = cx.weak_entity();
                let generation = self.chat.generation;
                card = card.child(
                    gpui::canvas(
                        move |bounds, w, cx| {
                            if bounds.intersects(&w.content_mask().bounds) {
                                w.defer(cx, move |_, cx| {
                                    let _ = view.update(cx, |v, cx| {
                                        v.load_chat_picture(key, generation, cx)
                                    });
                                });
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .w_full()
                    .h(px(154.)),
                );
            }
        }
        card.child(caption(label)).into_any_element()
    }
}
