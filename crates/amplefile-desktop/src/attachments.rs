use crate::appearance::theme::Color;
use super::*;
use crate::appearance::rgb;
use crate::controls::Button;
use gpui::{Div, div};
use gpui_component::{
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
    pub checking: usize,
    pub placeholder: String,
    link: Option<Entity<InputState>>,
}
impl FileManager {
    pub(super) fn drop_worker_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone().filter(|_| !self.agent) else {
            return;
        };
        let state = self.state.clone();
        let generation = self.chat.generation;
        self.chat.refs.checking += 1;
        let folder_id = folder.id.clone();
        let job = cx.background_executor().spawn(async move {
            let inputs = paths
                .into_iter()
                .map(|p| {
                    p.into_os_string().into_string().map_err(|_| {
                        std::io::Error::other("This filename cannot be sent to the harness.")
                    })
                })
                .collect::<std::io::Result<Vec<_>>>()?;
            let verified = amplefile_engine::worker_file_references(
                &state,
                &folder.root,
                &folder.id,
                &inputs,
            )?;
            Ok::<_, std::io::Error>(verified.into_iter().map(|a| a.target).collect::<Vec<_>>())
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |this, cx| {
                let Some(folder) = this
                    .folder
                    .as_ref()
                    .filter(|f| f.id == folder_id && this.chat.generation == generation)
                else {
                    return;
                };
                this.chat.refs.checking -= 1;
                match result {
                    Ok(paths) => {
                        for path in paths {
                            if !this.chat.refs.items.iter().any(|p| {
                                Path::new(p)
                                    .strip_prefix(&folder.root)
                                    .unwrap_or(Path::new(p))
                                    == Path::new(&path)
                            }) {
                                this.chat.refs.items.push(path);
                            }
                        }
                    }
                    Err(e) => this.chat.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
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
    fn inspector_references(&self) -> &[(String, amplefile_core::EntryKind)] {
        if self.chat.tab != crate::chat::PanelTab::Chat && !self.agent {
            &self.item_info.selection_refs
        } else {
            &[]
        }
    }
    fn explicit_references(&self) -> impl Iterator<Item = &String> {
        let contextual = !self.inspector_references().is_empty();
        self.chat.refs.items.iter().filter(move |path| {
            !contextual
                || self
                    .folder
                    .as_ref()
                    .is_none_or(|folder| !self.selected.contains(&folder.root.join(path)))
        })
    }
    pub(super) fn effective_references(&self) -> Vec<String> {
        self.inspector_references()
            .iter()
            .map(|(p, _)| p)
            .chain(self.explicit_references())
            .cloned()
            .collect()
    }
    pub(super) fn reference_summary(&self) -> (usize, Option<(&str, bool)>) {
        let selected = self.inspector_references();
        let first = selected
            .first()
            .map(|(p, k)| (p.as_str(), *k == amplefile_core::EntryKind::Folder))
            .or_else(|| {
                let path = self.explicit_references().next()?;
                let folder = self.folder.as_ref().is_some_and(|root| {
                    self.entries.iter().any(|e| {
                        e.path == root.root.join(path)
                            && e.kind == amplefile_core::EntryKind::Folder
                    })
                });
                Some((path.as_str(), folder))
            });
        (selected.len() + self.explicit_references().count(), first)
    }
    pub(super) fn remove_info_reference(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(folder) = &self.folder {
            let full = folder.root.join(path);
            self.selected.remove(&full);
            self.chat.refs.items.retain(|v| folder.root.join(v) != full);
        }
        self.refresh_item_info(cx);
        if self.chat.tab == crate::chat::PanelTab::History {
            self.show_history(cx);
        }
        cx.notify();
    }
    pub fn reference_chips(&self, cx: &Context<Self>) -> Option<Div> {
        let refs = &self.chat.refs;
        if self.chat.tab != crate::chat::PanelTab::Chat && !self.agent {
            let (count, first) = self.reference_summary();
            if let Some((path, folder)) = first {
                let target = path.to_owned();
                let name = places::folder_name(Path::new(path));
                let chip =
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded(px(6.))
                        .px(px(5.))
                        .bg(rgb(Color::Button))
                        .child(crate::views::entry_glyph(Path::new(path), folder, 14.))
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child(name.clone()),
                        )
                        .child(
                            Button::new("info-reference")
                                .ghost()
                                .compact()
                                .label("×")
                                .tooltip(format!("Remove {name}"))
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.remove_info_reference(&target, cx)
                                })),
                        );
                return Some(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(chip)
                        .when(count > 1, |v| {
                            v.child(
                                crate::views::caption(format!("+{}", count - 1)).flex_shrink_0(),
                            )
                        }),
                );
            }
        }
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
        Some(block.bg(rgb(Color::Panel)))
    }
}
