use super::*;
use crate::appearance::rgb;
use gpui::{Div, div};
use gpui_component::{
    button::Button,
    input::{Input, InputState},
    menu::DropdownMenu,
};
#[derive(Default, Clone)]
pub struct Draft {
    pub text: String,
    pub items: Vec<String>,
}
#[derive(Default)]
pub struct References {
    pub items: Vec<String>,
    link: Option<Entity<InputState>>,
}
impl FileManager {
    pub fn attach_selected(&mut self, cx: &mut Context<Self>) {
        for path in &self.selected {
            if let Some(s) = path.to_str() {
                if !self.chat.refs.items.iter().any(|v| v == s) {
                    self.chat.refs.items.push(s.into())
                }
            } else {
                self.chat.error = Some("This filename cannot be sent to the harness.".into());
            }
        }
        cx.notify()
    }
    fn pick_references(&mut self, w: &Window, cx: &mut Context<Self>) {
        let generation = self.chat.generation;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        cx.spawn_in(w, async move |this, w| {
            let selected = picker.await;
            let _ = this.update(w, |this, cx| {
                if generation != this.chat.generation {
                    return;
                }
                match selected {
                    Ok(Ok(Some(paths))) => {
                        for p in paths {
                            if let Some(s) = p.to_str() {
                                if !this.chat.refs.items.iter().any(|a| a == s) {
                                    this.chat.refs.items.push(s.into())
                                }
                            } else {
                                this.chat.error =
                                    Some("This filename cannot be sent to the harness.".into());
                            }
                        }
                    }
                    Ok(Err(e)) => this.chat.error = Some(e.to_string()),
                    _ => {}
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub fn attachment_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let owner = cx.weak_entity();
        let has_selection = !self.agent && !self.selected.is_empty();
        let agent = self.agent;
        Button::new("attach")
            .compact()
            .label("+")
            .tooltip("Attach Files, Folders, or Links")
            .dropdown_menu(move |mut menu, _, _| {
                let view = owner.clone();
                menu = menu.item(
                    gpui_component::menu::PopupMenuItem::new("Attach Files or Folders…").on_click(
                        move |_, w, cx| {
                            let _ = view.update(cx, |v, cx| v.pick_references(w, cx));
                        },
                    ),
                );
                if has_selection {
                    let view = owner.clone();
                    menu = menu.item(
                        gpui_component::menu::PopupMenuItem::new("Attach Selection").on_click(
                            move |_, _, cx| {
                                let _ = view.update(cx, |v, cx| v.attach_selected(cx));
                            },
                        ),
                    );
                }
                if agent {
                    let view = owner.clone();
                    menu = menu.item(
                        gpui_component::menu::PopupMenuItem::new("Attach Link…").on_click(
                            move |_, w, cx| {
                                let _ = view.update(cx, |v, cx| {
                                    let input =
                                        cx.new(|cx| InputState::new(w, cx).placeholder("https://"));
                                    input.update(cx, |s, cx| s.focus(w, cx));
                                    v.chat.refs.link = Some(input);
                                    cx.notify()
                                });
                            },
                        ),
                    );
                }
                menu
            })
    }
    pub fn reference_chips(&self, cx: &Context<Self>) -> Option<Div> {
        let refs = &self.chat.refs;
        if refs.items.is_empty() && refs.link.is_none() {
            return None;
        }
        let mut block = div().flex().flex_col().gap(px(3.));
        let mut chips = div().w_full().flex().flex_wrap().gap(px(3.));
        for (i, path) in refs.items.iter().enumerate() {
            let target = path.clone();
            let label = if path.contains("://") {
                path.clone()
            } else {
                places::folder_name(Path::new(path))
            };
            chips = chips.child(
                Button::new(("remove-reference", i))
                    .compact()
                    .label(format!("{label} ×"))
                    .tooltip(path.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.chat.refs.items.retain(|v| v != &target);
                        cx.notify()
                    })),
            );
        }
        block = block.child(chips);
        if let Some(input) = &refs.link {
            block = block.child(
                div()
                    .flex()
                    .gap(px(4.))
                    .child(Input::new(input).flex_1())
                    .child(
                        Button::new("add-link")
                            .label("Attach")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let Some(input) = &this.chat.refs.link else {
                                    return;
                                };
                                let target = input.read(cx).value().trim().to_owned();
                                if url::Url::parse(&target).is_ok_and(|u| {
                                    matches!(u.scheme(), "http" | "https")
                                        && u.host().is_some()
                                        && u.username().is_empty()
                                        && u.password().is_none()
                                }) {
                                    if !this.chat.refs.items.contains(&target) {
                                        this.chat.refs.items.push(target);
                                    }
                                    this.chat.refs.link = None;
                                    this.chat.error = None;
                                } else {
                                    this.chat.error = Some(
                                    "Choose an HTTP or HTTPS link without embedded credentials."
                                        .into(),
                                )
                                }
                                cx.notify()
                            })),
                    )
                    .child(
                        Button::new("cancel-link")
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chat.refs.link = None;
                                cx.notify()
                            })),
                    ),
            );
        }
        Some(block.bg(rgb(0x19191d)))
    }
}
